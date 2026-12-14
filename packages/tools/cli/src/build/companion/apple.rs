//! Live macOS (`.app` + `.dmg`) and iOS (`.ipa` or `ios-sim` `.app.zip`) Companion packaging.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_cli::manifest::NvManifest;

use super::commands::{
    build_ios_archive_command, build_ios_export_archive_command, build_ios_sim_zip_command,
    build_macos_dmg_command, ios_ipa_path, ios_sim_zip_path, macos_dmg_arch_label, macos_dmg_path,
    render_ios_export_options_plist, resolve_ios_companion_mode, IosCompanionPackageMode,
};
use super::desktop::build_desktop_companion_shell;
use super::{
    companion_ios_runtime_spec, companion_ios_sim_cache_dir,
    companion_ios_sim_cmake_configure_args, companion_ios_static_cache_dir,
    companion_ios_static_cmake_configure_args,
};
use crate::build::apple::devicectl::resolve_apple_team_id;
use crate::build::apple::ios_bundle::{
    package_ios_sim_app_bundle, resolve_apple_sdk, IOS_SIM_CMAKE_TARGET, IOS_SIM_RUST_TARGET,
};
use crate::build::apple::ios_device::{parse_ios_link_manifest, IOS_STATIC_HOST_CMAKE_TARGET};
use crate::build::apple::macos_bundle::{
    package_macos_app_bundle, run_checked as run_apple_checked, MacosBundleSpec,
};
use crate::build::apple::xcode_proj::emit_ios_xcode_project;
use crate::build::apple::xcode_script::IosXcodeProjectSpec;
use crate::build::export_pkg::native_libs::IOS_DEVICE_RUST_TARGET;
use crate::build::host_cache::{
    cmake_build_args, expected_cmake_generator, has_ninja_on_path, locate_cmake_shell_binary,
    reset_stale_cmake_cache, HostShell,
};
use crate::build::signing::apple::{
    build_apple_notarize_commands, resolve_apple_signing, ApplePlatform, ResolvedAppleMode,
    ResolvedAppleSigning,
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
    let shell_bin = if let Some(ref p) = prebuilt_bin {
        if !p.is_file() {
            return Err(format!(
                "NV_COMPANION_PREBUILT_SHELL_BIN does not exist: '{}'",
                p.display()
            ));
        }
        p.clone()
    } else {
        let (bin, _) = build_desktop_companion_shell(
            sdk_root,
            &app.target_directory,
            HostShell::Macos,
            plan.release,
            &app.host_modules,
        )?;
        bin
    };
    let info = app.manifest_app_info();
    // Sign the `.app` first; defer notarization to the `.dmg` below so we notarize once.
    let app_signing = ResolvedAppleSigning { notarize: None, ..signing.clone() };
    let bundle = package_macos_app_bundle(&MacosBundleSpec {
        out_dir: &plan.out_dir,
        manifest_dir: &app.manifest_dir,
        manifest,
        info: &info,
        shell: HostShell::Macos,
        shell_binary: &shell_bin,
        app_dylib: None,
        build_number: None,
        strip_symbols: plan.release,
        signing: &app_signing,
        auto_install_from_dmg: false,
        skip_notarize: false,
    })?;

    let unsigned = !matches!(signing.mode, ResolvedAppleMode::Certificate { .. });
    let executable = manifest.resolved_executable(&info);
    let arch_label = macos_dmg_arch_label(prebuilt_bin.as_deref());
    let dmg_path =
        macos_dmg_path(&plan.out_dir, &executable, &info.package_version, arch_label, unsigned);
    let dmg_stage = plan.out_dir.join(".dmg-stage");
    if dmg_stage.exists() {
        let _ = fs::remove_dir_all(&dmg_stage);
    }
    fs::create_dir_all(&dmg_stage)
        .map_err(|e| format!("failed to create '{}': {e}", dmg_stage.display()))?;
    run_apple_checked(
        "ditto",
        &[
            bundle.app_bundle.display().to_string(),
            dmg_stage.join(format!("{executable}.app")).display().to_string(),
        ],
    )?;
    #[cfg(unix)]
    {
        let _ = std::os::unix::fs::symlink("/Applications", dmg_stage.join("Applications"));
    }
    let dmg_cmd = build_macos_dmg_command(&dmg_stage, &manifest.resolved_name(&info), &dmg_path);
    run_resolved_command(&dmg_cmd, &BTreeMap::new())?;
    let _ = fs::remove_dir_all(&dmg_stage);

    if let ResolvedAppleMode::Certificate { ref identity, timestamp, ref keychain, .. } =
        signing.mode
    {
        let mut sign_dmg = crate::build::signing::ResolvedCommand::new("codesign");
        sign_dmg.args(["--force", "--sign", identity.as_str()]);
        if timestamp {
            sign_dmg.arg("--timestamp");
        }
        if let Some(kc) = keychain {
            sign_dmg.args(["--keychain", &kc.display().to_string()]);
        }
        sign_dmg.arg(dmg_path.display().to_string());
        run_resolved_command(&sign_dmg, &BTreeMap::new())?;
    }

    if let Some(ref notarize) = signing.notarize {
        let cmds = build_apple_notarize_commands(notarize, &dmg_path, &dmg_path);
        for cmd in cmds.into_iter().skip(1) {
            run_resolved_command(&cmd, &BTreeMap::new())?;
        }
    }

    Ok(BuiltAppArtifact::CompanionPackage {
        target: BuildTarget::Macos,
        primary_artifact: dmg_path,
        secondary_artifacts: vec![bundle.app_bundle],
        signed: !unsigned,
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

    let info = app.manifest_app_info();
    let bundle = package_ios_sim_app_bundle(
        &plan.out_dir,
        &app.manifest_dir,
        manifest,
        &info,
        &shell_bin,
        None,
        &signing,
        false,
        plan.release,
        None,
    )?;
    let zip = ios_sim_zip_path(&plan.out_dir, &manifest.resolved_executable(&info), &info.package_version);
    run_resolved_command(&build_ios_sim_zip_command(&bundle.app_bundle, &zip), &BTreeMap::new())?;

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
    let mut libtool_args = vec![
        "libtool".to_owned(),
        "-static".to_owned(),
        "-no_warning_for_no_symbols".to_owned(),
        "-o".to_owned(),
        merged_lib.display().to_string(),
    ];
    for lib in &link_manifest.libs {
        libtool_args.push(lib.display().to_string());
    }
    run_apple_checked("xcrun", &libtool_args)?;

    copy_file_ensuring_parent(&merged_lib, &plan.out_dir.join("HostLibs/iphoneos/libnv_ios_host.a"))?;

    let info = app.manifest_app_info();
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
    let archive_path = plan.out_dir.join(format!("{executable}.xcarchive"));
    let export_dir = plan.out_dir.join("ipa-export");
    if export_dir.exists() {
        let _ = fs::remove_dir_all(&export_dir);
    }
    let export_plist = plan.out_dir.join("ExportOptions.plist");
    fs::write(
        &export_plist,
        render_ios_export_options_plist(
            &ios_signing.team_id,
            &bundle_id,
            ios_signing.export_method,
            ios_signing.provisioning_profile_specifier.as_deref(),
        ),
    )
    .map_err(|e| format!("failed to write '{}': {e}", export_plist.display()))?;

    run_resolved_command(
        &build_ios_archive_command(&xcode_out.xcodeproj_dir, &executable, &archive_path, &ios_signing),
        &BTreeMap::new(),
    )?;
    run_resolved_command(
        &build_ios_export_archive_command(&archive_path, &export_plist, &export_dir, &ios_signing),
        &BTreeMap::new(),
    )?;
    let exported_ipa = find_exported_ipa(&export_dir, &executable)?;
    let final_ipa = ios_ipa_path(&plan.out_dir, &executable, &info.package_version);
    copy_file_ensuring_parent(&exported_ipa, &final_ipa)?;

    let style = if ios_signing.provisioning_profile_specifier.is_some() {
        "manual"
    } else {
        "automatic"
    };
    Ok(BuiltAppArtifact::CompanionPackage {
        target: BuildTarget::Ios,
        primary_artifact: final_ipa,
        secondary_artifacts: vec![archive_path, xcode_out.xcodeproj_dir],
        signed: true,
        signing_summary: format!(
            "team={}, method={}, style={style}",
            ios_signing.team_id, ios_signing.export_method
        ),
    })
}

/// Locates the exported `.ipa` inside `export_dir`, preferring `<executable>.ipa` and returning an
/// error if `xcodebuild -exportArchive` produced no `.ipa` file.
pub(crate) fn find_exported_ipa(export_dir: &Path, executable: &str) -> Result<PathBuf, String> {
    let preferred = export_dir.join(format!("{executable}.ipa"));
    if preferred.is_file() {
        return Ok(preferred);
    }
    let mut ipas: Vec<PathBuf> = fs::read_dir(export_dir)
        .map_err(|e| format!("failed to read iOS export directory '{}': {e}", export_dir.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("ipa"))
        .collect();
    ipas.sort();
    ipas.into_iter().next().ok_or_else(|| {
        format!(
            "xcodebuild -exportArchive succeeded but no .ipa file was found in '{}'",
            export_dir.display()
        )
    })
}
