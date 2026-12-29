//! Live macOS (`.app` + `.dmg`) and iOS (`.ipa` or `ios-sim` `.app.zip`) Companion packaging,
//! delegating packaging primitives to `crate::build::package::{macos, ios}`.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use nativeview_cli::manifest::NvManifest;

use super::commands::{resolve_ios_companion_mode, IosCompanionPackageMode};
use super::desktop::build_desktop_companion_shell;
use super::{
    companion_ios_runtime_spec, companion_ios_sim_cache_dir,
    companion_ios_sim_cmake_configure_args, companion_ios_static_cache_dir,
    companion_ios_static_cmake_configure_args,
};
use crate::build::apple::devicectl::resolve_apple_team_id;
use crate::build::apple::ios_bundle::{
    package_ios_sim_app_bundle_with_runtime, resolve_apple_sdk, IOS_SIM_CMAKE_TARGET,
    IOS_SIM_RUST_TARGET,
};
use crate::build::apple::ios_device::{
    build_host_archive, parse_ios_link_manifest, IOS_STATIC_HOST_CMAKE_TARGET,
};
use crate::build::apple::macos_bundle::run_checked as run_apple_checked;
use crate::build::apple::xcode_proj::emit_ios_xcode_project;
use crate::build::apple::xcode_script::IosXcodeProjectSpec;
use crate::build::export_pkg::native_libs::IOS_DEVICE_RUST_TARGET;
use crate::build::host_cache::{
    cmake_build_args, expected_cmake_generator, has_ninja_on_path, locate_cmake_shell_binary,
    reset_stale_cmake_cache, HostShell,
};
use crate::build::package::ios::{
    build_ios_sim_zip_command, execute_ios_archive_and_export, ios_ipa_path, ios_sim_zip_path,
    record_ios_package_manifest, IosArchiveExportSpec, IosManifestInputs,
};
use crate::build::package::macos::{
    package_macos, resolve_macos_pkg_signing_identity, MacosPackageSpec,
};
use crate::build::package::PackageFormat;
use crate::build::signing::apple::{
    resolve_apple_signing, ApplePlatform, ResolvedAppleMode, ResolvedAppleSigning,
};
use crate::build::signing::{run_resolved_command, OsEnv};
use crate::build::target::{
    ensure_matching_host_os, BuildTarget, BuiltAppArtifact, ResolvedBuildPlan,
};
use crate::build::web_bundle::copy_file_ensuring_parent;
use crate::cargo_env::{build_artifact, AppContext, NvSdkRoot};

pub(crate) fn build_macos_companion(
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
    team_opt: Option<&str>,
) -> Result<BuiltAppArtifact, String> {
    ensure_matching_host_os(BuildTarget::Macos)?;
    let signing: ResolvedAppleSigning = resolve_apple_signing(
        manifest,
        &plan.signing,
        team_opt,
        ApplePlatform::Macos,
        plan.release,
        &app.manifest_dir,
        &OsEnv,
    )?;
    let prebuilt_bin = env::var("NV_COMPANION_PREBUILT_SHELL_BIN")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let (shell_bin, rt_libs) = if let Some(ref p) = prebuilt_bin {
        if !p.is_file() {
            return Err(format!(
                "NV_COMPANION_PREBUILT_SHELL_BIN does not exist: '{}'",
                p.display()
            ));
        }
        let libs = crate::build::package::inventory::collect_staged_runtime_libs(p, &[]);
        (p.clone(), libs)
    } else {
        let (bin, _, libs) = build_desktop_companion_shell(
            sdk_root,
            &app.target_directory,
            HostShell::Macos,
            plan.release,
            &app.host_modules,
        )?;
        (bin, libs)
    };
    let info = app.manifest_app_info();
    let pkg_installer_id = resolve_macos_pkg_signing_identity(manifest, &OsEnv);
    let packaged = package_macos(&MacosPackageSpec {
        out_dir: &plan.out_dir,
        manifest_dir: &app.manifest_dir,
        manifest,
        info: &info,
        shell: HostShell::Macos,
        shell_binary: &shell_bin,
        universal_inputs: None,
        app_dylib: None,
        universal_dylib_inputs: None,
        runtime_libs: &rt_libs,
        universal_runtime_libs: None,
        host_modules: &app.host_modules,
        build_number: None,
        strip_symbols: plan.release,
        formats: &[PackageFormat::App, PackageFormat::Dmg],
        signing: &signing,
        pkg_installer_identity: pkg_installer_id.as_deref(),
        channel: "stable",
    })?;
    let dmg_path = packaged
        .dmg_path
        .ok_or_else(|| "macOS Companion packaging did not produce a .dmg artifact".to_owned())?;
    let signed = matches!(signing.mode, ResolvedAppleMode::Certificate { .. });

    Ok(BuiltAppArtifact::CompanionPackage {
        target: BuildTarget::Macos,
        primary_artifact: dmg_path,
        secondary_artifacts: vec![packaged.app_bundle],
        signed,
        signing_summary: signing.mode_summary(),
    })
}

pub(crate) fn build_ios_sim_companion(
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
) -> Result<BuiltAppArtifact, String> {
    ensure_matching_host_os(BuildTarget::IosSim)?;
    let signing = resolve_apple_signing(
        manifest,
        &plan.signing,
        None,
        ApplePlatform::IosSim,
        plan.release,
        &app.manifest_dir,
        &OsEnv,
    )?;
    let sdkroot = resolve_apple_sdk("iphonesimulator")?;
    let min_ios = manifest.apple.min_ios.as_str();
    crate::codegen::ensure_sdk_abi_headers(sdk_root)?;

    let runtime_lib = build_artifact(&companion_ios_runtime_spec(
        sdk_root.path(),
        &app.target_directory,
        IOS_SIM_RUST_TARGET,
        plan.release,
        Some(&sdkroot),
        min_ios,
    ))?;
    let source_dir = sdk_root.path().join("hosts/ios-shell");
    let build_dir = companion_ios_sim_cache_dir(
        &app.target_directory,
        plan.release,
        min_ios,
        &app.host_modules,
    );
    let use_ninja = has_ninja_on_path();
    reset_stale_cmake_cache(&build_dir, &source_dir, expected_cmake_generator(use_ninja))?;
    let cfg = companion_ios_sim_cmake_configure_args(
        &source_dir,
        &build_dir,
        plan.release,
        &app.host_modules,
        &runtime_lib,
        min_ios,
        use_ninja,
    );
    run_apple_checked("cmake", &cfg)?;
    let bld = cmake_build_args(&build_dir, IOS_SIM_CMAKE_TARGET, plan.profile, false);
    run_apple_checked("cmake", &bld)?;
    let shell_bin = locate_cmake_shell_binary(&build_dir, IOS_SIM_CMAKE_TARGET, plan.profile, "")
        .ok_or_else(|| format!("missing built '{IOS_SIM_CMAKE_TARGET}' in '{}'", build_dir.display()))?;

    let runtime_libs =
        crate::build::package::inventory::collect_staged_runtime_libs(&shell_bin, &[]);
    let info = app.manifest_app_info();
    let bundle = package_ios_sim_app_bundle_with_runtime(
        &plan.out_dir,
        &app.manifest_dir,
        manifest,
        &info,
        &shell_bin,
        None,
        &runtime_libs,
        &app.host_modules,
        &signing,
        false,
        plan.release,
        None,
    )?;
    let zip = ios_sim_zip_path(&plan.out_dir, &manifest.resolved_executable(&info), &info.package_version);
    run_resolved_command(&build_ios_sim_zip_command(&bundle.app_bundle, &zip), &BTreeMap::new())?;
    let _ = record_ios_package_manifest(
        &plan.out_dir,
        manifest,
        &info,
        "stable",
        IosManifestInputs { sim_zip_path: Some(&zip), ..IosManifestInputs::default() },
    )?;

    Ok(BuiltAppArtifact::CompanionPackage {
        target: BuildTarget::IosSim,
        primary_artifact: zip,
        secondary_artifacts: vec![bundle.app_bundle],
        signed: false,
        signing_summary: signing.mode_summary(),
    })
}

pub(crate) fn build_ios_companion(
    app: &AppContext,
    sdk_root: &NvSdkRoot,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
    team_opt: Option<&str>,
    xcode_only: bool,
    open_xcode: bool,
) -> Result<BuiltAppArtifact, String> {
    ensure_matching_host_os(BuildTarget::Ios)?;
    let mode = resolve_ios_companion_mode(manifest, plan, team_opt, &OsEnv)?;
    if let IosCompanionPackageMode::SimulatorZipFallback { ref reason } = mode
        && !xcode_only
    {
        println!("==> iOS Companion fallback: {reason}");
        return build_ios_sim_companion(app, sdk_root, manifest, plan);
    }

    let sdkroot = resolve_apple_sdk("iphoneos")?;
    let min_ios = manifest.apple.min_ios.as_str();
    crate::codegen::ensure_sdk_abi_headers(sdk_root)?;

    let runtime_lib = build_artifact(&companion_ios_runtime_spec(
        sdk_root.path(),
        &app.target_directory,
        IOS_DEVICE_RUST_TARGET,
        plan.release,
        Some(&sdkroot),
        min_ios,
    ))?;
    let source_dir = sdk_root.path().join("hosts/ios-shell");
    let build_dir = companion_ios_static_cache_dir(
        &app.target_directory,
        "iphoneos",
        plan.release,
        min_ios,
        &app.host_modules,
    );
    let use_ninja = has_ninja_on_path();
    reset_stale_cmake_cache(&build_dir, &source_dir, expected_cmake_generator(use_ninja))?;
    let cfg = companion_ios_static_cmake_configure_args(
        &source_dir,
        &build_dir,
        "iphoneos",
        plan.release,
        &app.host_modules,
        &runtime_lib,
        min_ios,
        use_ninja,
    );
    run_apple_checked("cmake", &cfg)?;
    let bld = cmake_build_args(&build_dir, IOS_STATIC_HOST_CMAKE_TARGET, plan.profile, false);
    run_apple_checked("cmake", &bld)?;

    let raw_manifest = fs::read_to_string(build_dir.join("nv_ios_link_manifest.txt"))
        .map_err(|e| format!("missing nv_ios_link_manifest.txt: {e}"))?;
    let link_manifest = parse_ios_link_manifest(&raw_manifest);
    let merged_lib = build_dir.join("libnv_ios_host.a");
    build_host_archive(&link_manifest.archive_inputs, &merged_lib)?;

    copy_file_ensuring_parent(&merged_lib, &plan.out_dir.join("HostLibs/iphoneos/libnv_ios_host.a"))?;

    let info = app.manifest_app_info();
    crate::build::package::updater_config::stage_updater_config_if_needed(
        manifest,
        &info,
        Some("ios"),
        Some("arm64"),
        &app.host_modules,
        &plan.out_dir,
    )?;
    for src_lib in crate::build::package::inventory::collect_staged_runtime_libs(&merged_lib, &[]) {
        if let Some(name) = src_lib.file_name().and_then(|n| n.to_str()) {
            copy_file_ensuring_parent(&src_lib, &plan.out_dir.join("Frameworks").join(name))?;
        }
    }
    let executable = manifest.resolved_executable(&info);
    let display_name = manifest.resolved_name(&info);
    let bundle_id = manifest.resolved_id(&info);
    let env_team = env::var("NV_SIGN_APPLE_TEAM_ID")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| env::var("NV_APPLE_TEAM_ID").ok());
    let manifest_team =
        manifest.signing.apple.team_id.as_deref().or(manifest.apple.team_id.as_deref());
    let (team_id, _) = resolve_apple_team_id(team_opt, env_team.as_deref(), manifest_team, true)?;

    let info_plist_xml = manifest.emit_ios_info_plist(&info);
    let entitlements_xml = manifest.emit_ios_entitlements_plist_with_team(team_id.as_deref());
    let privacy_manifest_xml =
        crate::build::hygiene::privacy::render_apple_privacy_manifest_xml(&app.host_modules);
    let extra_fw_bundles = crate::build::apple::ios_device::reconcile_ios_framework_dir(
        &plan.out_dir.join("Frameworks"),
        &link_manifest.framework_bundles,
        false,
    )?;
    let xcode_out = emit_ios_xcode_project(&IosXcodeProjectSpec {
        out_dir: &plan.out_dir,
        executable: &executable,
        display_name: &display_name,
        bundle_id: &bundle_id,
        version: &info.package_version,
        build_number: None,
        min_ios,
        team_id: team_id.as_deref(),
        info_plist_xml: &info_plist_xml,
        entitlements_xml: entitlements_xml.as_deref(),
        pair_only: true,
        static_app: false,
        frameworks: &link_manifest.frameworks,
        link_flags: &link_manifest.link_flags,
        extra_framework_bundles: &extra_fw_bundles,
        privacy_manifest_xml: Some(&privacy_manifest_xml),
        app_manifest_path: &app.manifest_path,
        app_package_name: &app.package_name,
        app_lib_name: &app.lib_name,
        cargo_target_dir: &app.target_directory,
        framework_bundle_id: &format!("{bundle_id}.nvapp"),
        app: &manifest.app,
        app_clip: None,
        size_opt: plan.profile.is_size_opt(),
    })?;
    if open_xcode {
        let _ = Command::new("open").arg(&xcode_out.xcodeproj_dir).status();
    }
    if xcode_only {
        return Ok(BuiltAppArtifact::CompanionPackage {
            target: BuildTarget::Ios,
            primary_artifact: xcode_out.xcodeproj_dir,
            secondary_artifacts: Vec::new(),
            signed: false,
            signing_summary: "xcode-only".to_owned(),
        });
    }

    let IosCompanionPackageMode::SignedIpa(ios_signing) = mode else {
        return build_ios_sim_companion(app, sdk_root, manifest, plan);
    };
    let exported = execute_ios_archive_and_export(&IosArchiveExportSpec {
        out_dir: &plan.out_dir,
        xcodeproj_dir: &xcode_out.xcodeproj_dir,
        scheme_name: &executable,
        configuration: "Release",
        derived_data: None,
        bundle_id: &bundle_id,
        clip_exe: None,
        standalone_app_clip: false,
        signing: &ios_signing,
        run_export: true,
        upload: false,
        testflight_internal_only: manifest.resolved_testflight_internal_only(),
        export_dir_name: "ipa-export",
    })?;
    let exported_ipa = exported.ipa_path.ok_or_else(|| {
        format!(
            "xcodebuild -exportArchive succeeded but no .ipa file was found in '{}'",
            plan.out_dir.join("ipa-export").display()
        )
    })?;
    let final_ipa = ios_ipa_path(&plan.out_dir, &executable, &info.package_version);
    copy_file_ensuring_parent(&exported_ipa, &final_ipa)?;
    let _ = record_ios_package_manifest(
        &plan.out_dir,
        manifest,
        &info,
        "stable",
        IosManifestInputs {
            archive_path: Some(&exported.archive_path),
            ipa_path: Some(&final_ipa),
            sim_zip_path: None,
            signed: true,
        },
    )?;

    let style = if ios_signing.provisioning_profile_specifier.is_some() {
        "manual"
    } else {
        "automatic"
    };
    Ok(BuiltAppArtifact::CompanionPackage {
        target: BuildTarget::Ios,
        primary_artifact: final_ipa,
        secondary_artifacts: vec![exported.archive_path, xcode_out.xcodeproj_dir],
        signed: true,
        signing_summary: format!(
            "team={}, method={}, style={style}",
            ios_signing.team_id,
            ios_signing.export_method.as_str()
        ),
    })
}
